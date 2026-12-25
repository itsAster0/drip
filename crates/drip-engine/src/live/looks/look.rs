//! What `drip look` asks about the themes. Nothing on a phone calls this, so no app has it in its library.

use super::{DARK, Got, Group, LESS_MOTION, Looks, Theme, WIDE};

/// A name of a theme in the table of colours.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Placed {
    /// 0 is the theme that the app has now.
    pub theme: i64,
    /// As `drip_code::views::named` makes it.
    pub name: i64,
}

/// What a theme says about a name, and the number of the theme that says it.
#[derive(Clone, PartialEq, Debug)]
pub struct Found {
    pub theme: i64,
    /// The value that counts, also when the app changed it with `with(..)`.
    pub value: f64,
    /// For a font: its family, and whether it's bold.
    pub font: Option<(String, bool)>,
}

impl Looks {
    /// The number of the theme that the app has now, and what `Theme.use` got, which is empty when nobody called it.
    pub fn used(&self) -> (i64, &str) {
        (self.theme, &self.asked)
    }

    /// Whether it's dark, wide, and without motion now.
    pub fn phone(&self) -> [bool; 3] {
        [DARK, WIDE, LESS_MOTION].map(|bit| self.now & bit != 0)
    }

    pub(in super::super) fn placed(&self, place: u32) -> Option<Placed> {
        let it = self.places.get(place as usize)?;
        Some(Placed {
            theme: it.theme,
            name: it.name,
        })
    }

    /// What counts for a name in one of the groups `colors`, `dark`, `space`, `corners` and `fonts` of the theme that the app has.
    pub fn found(&self, group: &str, name: i64) -> Option<Found> {
        let group = match group {
            "colors" => Group::Color,
            "dark" => Group::Dark,
            "space" => Group::Space,
            "corners" => Group::Corner,
            _ => return self.found_font(name),
        };
        let says = |it: &&Theme| it.values.iter().any(|it| (it.0, it.1) == (group, name));
        let theme = self.chain(0).find(says);
        let theme = theme.or_else(|| self.others().find(says))?.number;
        Some(Found {
            theme,
            value: self.value(0, name, group)?,
            font: None,
        })
    }

    fn found_font(&self, name: i64) -> Option<Found> {
        let says = |it: &&Theme| it.fonts.iter().any(|it| it.0 == name);
        let theme = self.chain(0).chain(self.others()).find(says)?.number;
        let (family, size, bold) = self.font_of(0, Some(Got::Font(u32::MAX, name as f64, false)));
        Some(Found {
            theme,
            value: f64::from(size),
            font: Some((family.to_string(), bold)),
        })
    }
}
