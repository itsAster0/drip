//! Contrast as WCAG 2.2 counts it.

/// Red, green and blue from 0 to 1.
pub type Rgb = [f64; 3];

pub fn rgb(color: u32) -> Rgb {
    [16, 8, 0].map(|by| f64::from(color >> by & 0xff) / 255.0)
}

/// `0xRRGGBB`
pub fn whole(color: Rgb) -> u32 {
    let part = |at: usize| ((color[at] * 255.0).round() as u32).min(255);
    part(0) << 16 | part(1) << 8 | part(2)
}

/// One colour over another. 1 hides what is below.
pub fn over(top: Rgb, below: Rgb, opacity: f64) -> Rgb {
    [0, 1, 2].map(|at| top[at] * opacity + below[at] * (1.0 - opacity))
}

fn light(color: Rgb) -> f64 {
    let part = |it: f64| match it <= 0.04045 {
        true => it / 12.92,
        false => ((it + 0.055) / 1.055).powf(2.4),
    };
    0.2126 * part(color[0]) + 0.7152 * part(color[1]) + 0.0722 * part(color[2])
}

/// From 1 for the same colour to 21 for black on white.
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The closest colour to `ink` that has this contrast with all of `behind`: more of black or of white. Nothing when neither is enough.
pub fn enough(ink: Rgb, behind: &[Rgb], least: f64) -> Option<Rgb> {
    let good = |color: Rgb| {
        // As it's written, with whole numbers.
        let color = rgb(whole(color));
        behind.iter().all(|it| contrast(color, *it) >= least)
    };
    let steps = (0..=100).map(|it| f64::from(it) / 100.0);
    let mut all = steps.flat_map(|by| [0.0, 1.0].map(|end| over([end; 3], ink, by)));
    all.find(|it| good(*it))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_are_those_of_the_standard() {
        let of = |a, b| (contrast(rgb(a), rgb(b)) * 100.0).round() / 100.0;
        assert_eq!(of(0x000000, 0xffffff), 21.0);
        assert_eq!(of(0xffffff, 0xffffff), 1.0);
        // The known pair around the limit, in both orders.
        assert_eq!(of(0x767676, 0xffffff), 4.54);
        assert_eq!(of(0xffffff, 0x777777), 4.48);
    }

    #[test]
    fn a_colour_that_is_enough_is_close_to_the_first_one() {
        let white = [rgb(0xffffff)];
        let better = enough(rgb(0x999999), &white, 4.5).unwrap();
        assert!(contrast(rgb(whole(better)), white[0]) >= 4.5);
        assert!(contrast(better, white[0]) < 4.8, "{:06x}", whole(better));
        assert_eq!(whole(enough(rgb(0x111111), &white, 4.5).unwrap()), 0x111111);
        // Nothing can be read on both.
        assert!(enough(rgb(0x999999), &[rgb(0), rgb(0xffffff)], 7.0).is_none());
    }
}
