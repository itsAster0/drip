//! The phone and the command line use the same warning order. Between events only.
use drip_code::border::Value;
use drip_code::settings::{MB, Settings};
use drip_engine::live::{Live, Outside};
use drip_vm::Vm;

pub struct Pressure {
    pub band: u8,
    pub high: bool,
    pub hard: usize,
    percent: usize,
    cleaning: bool,
    pending: Option<usize>,
    warned: bool,
    saved_warned: bool,
    told: [bool; 2],
    adjusted: std::collections::BTreeSet<String>,
}

pub struct High {
    pub event: &'static str,
    pub used: usize,
    pub limit: usize,
}

impl High {
    pub fn inputs(&self) -> Vec<Value> {
        vec![Value::Record(vec![
            Value::Int(self.used as i64),
            Value::Int(self.limit as i64),
        ])]
    }

    pub fn message(&self) -> String {
        format!(
            "{}: {} KB of {} KB",
            self.event,
            self.used / 1024,
            self.limit / 1024
        )
    }
}

impl Pressure {
    pub fn new(settings: Settings) -> Self {
        Self {
            band: 0,
            high: false,
            hard: settings.memory as usize,
            percent: settings.warn as usize,
            cleaning: false,
            pending: None,
            warned: false,
            saved_warned: false,
            told: [false; 2],
            adjusted: Default::default(),
        }
    }

    fn warning(&self) -> usize {
        (self.hard as u64 * self.percent as u64 / 100) as usize
    }

    pub fn sample(&mut self, vm: &Vm) {
        let used = vm.used();
        self.band = self.band.max((used >> 25).min(4) as u8);
        if used < self.warning() * 4 / 5 {
            self.warned = false;
        }
    }

    /// A computed setting shares the caller's bounds even in a test or a Drip answer.
    pub fn bound(
        &mut self,
        name: &str,
        inputs: &[Value],
        settings: Settings,
        mut say: impl FnMut(&str),
    ) -> Value {
        let [
            value,
            Value::Int(low),
            Value::Int(high),
            Value::Int(ceiling),
            Value::Text(site),
            rest @ ..,
        ] = inputs
        else {
            return Value::Nil;
        };
        let high = match ceiling {
            1 => (*high).min(self.hard as i64),
            2 => (*high).min(settings.saved.into()),
            _ => *high,
        }
        .max(*low);
        let adjusted = match (name, value) {
            ("Bounds.number", Value::Int(n)) => Value::Int((*n).clamp(*low, high)),
            ("Bounds.string", Value::Text(text)) => {
                let n = text.chars().count() as i64;
                if (*low..=high).contains(&n) {
                    Value::Text(text.clone())
                } else if let Some(Value::Text(fallback)) = rest.first() {
                    Value::Text(fallback.clone())
                } else {
                    return Value::Nil;
                }
            }
            _ => return Value::Nil,
        };
        if &adjusted != value && self.adjusted.len() < 1000 && self.adjusted.insert(site.clone()) {
            say(&format!("Adjusted {site} to its allowed range"));
        }
        adjusted
    }

    pub fn change(
        &mut self,
        live: &mut Live<Vm>,
        name: &str,
        inputs: &[Value],
        mut say: impl FnMut(&str),
    ) -> bool {
        let [Value::Int(value)] = inputs else {
            return false;
        };
        let (index, low, high) = match name {
            "Memory.limit" => (0, 32 * MB, live.settings.memory),
            "Memory.warn_at" => (1, 1, 99),
            _ => return false,
        };
        let chosen = (*value).clamp(low.into(), high.into());
        if chosen != *value && !std::mem::replace(&mut self.told[index], true) {
            say(&format!("{name} adjusted to {chosen}"));
        }
        if index == 1 {
            self.percent = chosen as usize;
        } else if live.vm.used() > chosen as usize {
            self.pending = Some(chosen as usize);
            live.vm.start_clean();
        } else {
            self.pending = None;
            self.hard = live.vm.set_limit(chosen as usize);
        }
        true
    }

    pub fn due(&mut self, live: &mut Live<Vm>) -> bool {
        let trim = live.settings.trim as usize;
        let used = live.saved().map_or(0, |s| s.size());
        if used < trim * 4 / 5 {
            self.saved_warned = false;
        }
        self.pending.is_some()
            || self.cleaning
            || (!self.warned && live.vm.used() >= self.warning())
            || (used >= trim && !self.saved_warned)
    }

    /// One piece. A warning is a separate event, after cleanup has finished.
    pub fn clean(
        &mut self,
        live: &mut Live<Vm>,
        out: &mut impl Outside,
        work: usize,
        mut say: impl FnMut(&str),
    ) -> (bool, Option<High>) {
        self.sample(&live.vm);
        if !self.cleaning && !self.warned && live.vm.used() >= self.warning() {
            live.vm.start_clean();
            self.cleaning = true;
        }
        if live.clean(work) {
            return (true, None);
        }
        if let Some(bytes) = self.pending.take() {
            self.hard = live.vm.set_limit(bytes);
            if self.hard > bytes && !std::mem::replace(&mut self.told[0], true) {
                say("Memory.limit adjusted to the bytes still in use");
            }
        }
        self.sample(&live.vm);
        let used = live.vm.used();
        if !self.warned && used >= self.warning() {
            if !self.cleaning || live.release_idle(out) {
                self.cleaning = true;
                live.vm.start_clean();
                return (true, None);
            }
            self.cleaning = false;
            self.high = true;
            self.warned = true;
            return (
                true,
                Some(High {
                    event: "Memory.high",
                    used,
                    limit: self.hard,
                }),
            );
        }
        self.cleaning = false;
        let used = live.saved().map_or(0, |s| s.size());
        let trim = live.settings.trim as usize;
        if used < trim * 4 / 5 {
            self.saved_warned = false
        }
        if !self.saved_warned && used >= trim {
            self.saved_warned = true;
            return (
                true,
                Some(High {
                    event: "Saved.high",
                    used,
                    limit: live.settings.saved as usize,
                }),
            );
        }
        (false, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computed_text_out_of_range_uses_setting_fallback_and_reports_once() {
        let settings = Settings::default();
        let mut pressure = Pressure::new(settings);
        let mut said = vec![];
        let mut check = |val: &str| {
            pressure.bound(
                "Bounds.string",
                &[
                    Value::Text(val.into()),
                    Value::Int(4),
                    Value::Int(12),
                    Value::Int(0),
                    Value::Text("net.host at app:10".into()),
                    Value::Text("in.example".into()),
                ],
                settings,
                |msg| said.push(msg.to_string()),
            )
        };
        // Too short: falls back to setting's value, never pads with spaces.
        assert_eq!(check("a"), Value::Text("in.example".into()));
        // Too long: falls back to setting's value, reported only once for this site.
        assert_eq!(
            check("way.too.long.in.example"),
            Value::Text("in.example".into())
        );
        // In range: kept unchanged.
        assert_eq!(check("ok.in"), Value::Text("ok.in".into()));
        assert_eq!(said.len(), 1);
        // Numbers still clamp to the nearest bound.
        let clamped = pressure.bound(
            "Bounds.number",
            &[
                Value::Int(0),
                Value::Int(10),
                Value::Int(100),
                Value::Int(0),
                Value::Text("net.wait at app:20".into()),
            ],
            settings,
            |msg| said.push(msg.to_string()),
        );
        assert_eq!(clamped, Value::Int(10));
        assert_eq!(said.len(), 2);
    }
}
