use super::{CITIES, Clock, Mode, Tab, View, controls::PRESETS};
use mintley_api::native::clock::{valid_time, week};

fn interval(seconds: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600 % 100,
        seconds / 60 % 60,
        seconds % 60
    )
}

impl Clock {
    pub fn view(&self) -> View {
        let mut v = View {
            tab: self.tab as usize,
            ..View::default()
        };
        if self.alert() {
            let slot = self.active_slot();
            v.alert = true;
            if slot == 0 {
                v.title = "Time’s up".into();
                v.digits = "00:00:00".into();
                v.detail = "Timer finished".into();
            } else {
                v.title = "Alarm".into();
                v.digits = self.format.format(self.state.alarms[slot - 1].minute);
                v.detail = format!("Daily alarm {slot}");
            }
            v.controls = ["Snooze 5 min", "", "Dismiss"];
            return v;
        }
        let enter = match self.tab {
            Tab::Clock => self.world_view(&mut v),
            Tab::Alarms => self.alarm_view(&mut v),
            Tab::Timer => self.timer_view(&mut v),
            Tab::Stopwatch => self.watch_view(&mut v),
        };
        if self.mode == Mode::Tabs {
            v.controls = match self.tab {
                Tab::Clock => ["Stopwatch", enter, "Alarms"],
                Tab::Alarms => ["Clock", enter, "Timer"],
                Tab::Timer => ["Alarms", enter, "Stopwatch"],
                Tab::Stopwatch => ["Timer", enter, "Clock"],
            };
        }
        v
    }

    fn world_view(&self, v: &mut View) -> &'static str {
        v.title = "Local time".into();
        v.digits = self
            .local
            .map_or_else(|| "--:--".into(), |(_, m)| self.format.format(m));
        v.detail = if let Some(w) = self.local.and_then(|(d, _)| week(d)) {
            let day = [
                "Monday",
                "Tuesday",
                "Wednesday",
                "Thursday",
                "Friday",
                "Saturday",
                "Sunday",
            ][w.weekday];
            format!("{day}, {} {}", w.days[w.weekday], w.month)
        } else {
            "Waiting for time sync".into()
        };
        for (i, row) in v.rows.iter_mut().enumerate() {
            let (name, offset) = CITIES[(self.state.city + i) % CITIES.len()];
            let digits = if valid_time(self.utc) {
                self.format
                    .format(((self.utc / 60_000) as i32 + offset).rem_euclid(1440) as u16)
            } else {
                "--:--".into()
            };
            *row = (name.into(), digits);
        }
        v.controls = ["Previous", "Done", "Next"];
        "World clock"
    }

    fn alarm_view(&self, v: &mut View) -> &'static str {
        let a = self.state.alarms[self.selected];
        let toggle = if a.enabled { "turn off" } else { "turn on" };
        v.digits = self.format.format(a.minute);
        v.title = format!(
            "Alarm {}  ·  {}",
            self.selected + 1,
            if a.enabled { "Daily" } else { "Off" }
        );
        v.detail = format!("Swipe to choose an alarm  ·  Hold left to {toggle}");
        for (i, alarm) in self.state.alarms.iter().enumerate() {
            let state = if self.ends[i + 1].is_some() {
                "Snoozed"
            } else if alarm.enabled {
                "Daily"
            } else {
                "Off"
            };
            v.rows[i] = (
                format!("Alarm {}  ·  {state}", i + 1),
                self.format.format(alarm.minute),
            );
        }
        if let Mode::AlarmEdit(field) = self.mode {
            v.digits = self.format.format((self.draft / 60) as u16);
            v.field = Some(field);
            let name = match field {
                0 => "hours",
                1 => "minutes",
                _ => "AM/PM",
            };
            v.title = format!("Alarm {}  ·  Set {name}", self.selected + 1);
            v.detail = "Tap for 1  ·  Swipe for 10  ·  Hold center to cancel".into();
            let next = match field {
                0 => "Minutes",
                1 if self.format.twelve_hour => "AM/PM",
                _ => "Save & turn on",
            };
            v.controls = if field == 2 {
                v.detail = "Tap left for AM  ·  Right for PM  ·  Hold center to cancel".into();
                ["AM", next, "PM"]
            } else {
                ["Decrease", next, "Increase"]
            };
            if let Some(tens) = self.tens {
                let start = field * 3;
                v.digits
                    .replace_range(start..start + 2, &format!("{tens}-"));
                v.detail = "Enter the second digit".into();
                v.controls[1] = "";
            }
        } else if self.local.is_none() && a.enabled {
            v.title = format!("Alarm {}  ·  Waiting for time sync", self.selected + 1);
        }
        "Set time"
    }

    fn timer_view(&self, v: &mut View) -> &'static str {
        if self.running() || self.state.paused_ms > 0 {
            let running = self.running();
            v.title = if running { "Time left" } else { "Paused" }.into();
            v.digits = interval(self.remaining().div_ceil(1000));
            if running && self.ends[0].is_none() {
                v.detail = "Waiting for time sync".into();
                v.digits = "--:--:--".into();
                v.controls = ["Reset", "", ""];
            } else {
                v.detail = "Hold center to return".into();
                v.controls = ["Reset", if running { "Pause" } else { "Resume" }, "+1 min"];
            }
            return "Controls";
        }
        v.digits = interval(self.state.timer_seconds.into());
        v.title = "Timer".into();
        v.detail = "Choose a preset or set your own time".into();
        match self.mode {
            Mode::Presets(i) => {
                let custom = PRESETS[i] == 0;
                if !custom {
                    v.digits = interval(PRESETS[i].into());
                }
                v.title = if custom {
                    "Custom timer".into()
                } else {
                    format!("Preset {} of {}", i + 1, PRESETS.len() - 1)
                };
                v.detail = "Hold center to return".into();
                v.controls = [
                    "Previous",
                    if custom { "Set time" } else { "Start" },
                    "Next",
                ];
            }
            Mode::TimerEdit(field) => {
                v.digits = interval(self.draft.into());
                edit(v, field, 2, "Start");
                if field == 2 && self.draft == 0 {
                    v.detail = "Set at least one second".into();
                    v.controls[1] = "";
                }
            }
            _ => {}
        }
        "Set timer"
    }

    fn watch_view(&self, v: &mut View) -> &'static str {
        let running = self.watch.started.is_some();
        let ms = self.watch.time(self.ms);
        v.title = if running {
            "Running"
        } else if ms == 0 {
            "Stopwatch"
        } else {
            "Paused"
        }
        .into();
        v.digits = interval(ms / 1000);
        v.detail = if ms >= 360_000_000 {
            format!("{} full hours elapsed", ms / 3_600_000)
        } else if running || ms == 0 {
            "Hold center to return".into()
        } else {
            format!("{}.{:02}", v.digits, ms / 10 % 100)
        };
        for (i, row) in v
            .rows
            .iter_mut()
            .enumerate()
            .take(self.watch.lap_count as usize)
        {
            let lap = self.watch.laps[i];
            *row = (
                format!("Lap {}", self.watch.lap_count - i as u32),
                format!("{}.{:02}", interval(lap / 1000), lap / 10 % 100),
            );
        }
        v.controls = if running {
            ["", "Pause", "Lap"]
        } else if ms == 0 {
            ["", "Start", ""]
        } else {
            ["Reset", "Resume", ""]
        };
        "Controls"
    }
}

fn edit(v: &mut View, field: usize, last: usize, action: &'static str) {
    v.title = format!("Set {}", ["hours", "minutes", "seconds"][field]);
    v.field = Some(field);
    v.detail = "Swipe to change by 10".into();
    v.controls = [
        "Decrease",
        if field == last { action } else { "Next" },
        "Increase",
    ];
}
